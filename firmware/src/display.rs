use esp_idf_svc::sys::esp;
use esp_idf_svc::sys::hx8394_vendor_config_t__bindgen_ty_1 as hx8394_mipi_config_t;
use esp_idf_svc::sys::{
    self, ESP_OK, EspError, gpio_num_t_GPIO_NUM_7, gpio_num_t_GPIO_NUM_8, gpio_num_t_GPIO_NUM_NC,
    i2c_master_probe, i2c_port_t_I2C_NUM_0, rs_cache_flags_RS_CACHE_MSYNC_FLAG_DIR_C2M,
};

static REFRESHES: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

unsafe extern "C" fn on_refresh_done(
    _panel: sys::esp_lcd_panel_handle_t,
    _edata: *mut sys::esp_lcd_dpi_panel_event_data_t,
    _ctx: *mut core::ffi::c_void,
) -> bool {
    REFRESHES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    false
}

// todo: ...fix all of this
// we make a lot of assumptions here
pub struct Display {
    panel: sys::esp_lcd_panel_handle_t,
    io: sys::esp_lcd_panel_io_handle_t,
    bus: sys::esp_lcd_dsi_bus_handle_t,
    _ldo: sys::esp_ldo_channel_handle_t,
    fbs: [*mut core::ffi::c_void; 2],
    front: usize,
    flip_mark: u32,
}

impl Display {
    pub const WIDTH: usize = 720;
    pub const HEIGHT: usize = 1280;
    pub const BYTES_PER_PIXEL: usize = if cfg!(feature = "rgb565") { 2 } else { 3 };
    pub const PIXEL_FORMAT: u8 = if cfg!(feature = "rgb565") {
        lib::protocol::PIXEL_RGB565
    } else {
        lib::protocol::PIXEL_RGB888
    };
    pub fn new() -> Result<Self, EspError> {
        unsafe {
            let mut ldo_mipi_phy: sys::esp_ldo_channel_handle_t = std::ptr::null_mut();
            let cfg = sys::esp_ldo_channel_config_t {
                chan_id: 3,
                voltage_mv: 2500,
                ..Default::default()
            };
            esp!(sys::esp_ldo_acquire_channel(&cfg, &mut ldo_mipi_phy))?;

            let mut mipi_dsi_bus: sys::esp_lcd_dsi_bus_handle_t = std::ptr::null_mut();
            let bus_cfg = sys::esp_lcd_dsi_bus_config_t {
                bus_id: 0,
                num_data_lanes: 2,
                phy_clk_src: 0,
                lane_bit_rate_mbps: if cfg!(feature = "rgb565") { 700 } else { 1000 },
                ..Default::default()
            };
            esp!(sys::esp_lcd_new_dsi_bus(&bus_cfg, &mut mipi_dsi_bus))?;

            let mut mipi_dbi_io: sys::esp_lcd_panel_io_handle_t = std::ptr::null_mut();
            let dbi_cfg = sys::esp_lcd_dbi_io_config_t {
                virtual_channel: 0,
                lcd_cmd_bits: 8,
                lcd_param_bits: 8,
                ..Default::default()
            };
            esp!(sys::esp_lcd_new_panel_io_dbi(
                mipi_dsi_bus,
                &dbi_cfg,
                &mut mipi_dbi_io
            ))?;

            let mut panel_handle: sys::esp_lcd_panel_handle_t = std::ptr::null_mut();
            #[allow(unused_mut)]
            let mut dpi_cfg = sys::rs_hx8394_dpi_config();
            #[cfg(not(feature = "rgb565"))]
            {
                dpi_cfg.pixel_format = sys::lcd_color_rgb_pixel_format_t_LCD_COLOR_PIXEL_FORMAT_RGB888;
                dpi_cfg.in_color_format = sys::lcd_color_format_t_LCD_COLOR_FMT_RGB888;
                dpi_cfg.out_color_format = sys::lcd_color_format_t_LCD_COLOR_FMT_RGB888;
                dpi_cfg.dpi_clock_freq_mhz = 60;
            }
            let mut vendor_cfg = sys::hx8394_vendor_config_t {
                init_cmds: std::ptr::null(),
                init_cmds_size: 0,
                mipi_config: hx8394_mipi_config_t {
                    dsi_bus: mipi_dsi_bus,
                    dpi_config: &dpi_cfg,
                    lane_num: 2,
                },
            };
            let panel_cfg = sys::esp_lcd_panel_dev_config_t {
                reset_gpio_num: -1,
                __bindgen_anon_1: sys::esp_lcd_panel_dev_config_t__bindgen_ty_1 {
                    rgb_ele_order: sys::lcd_rgb_element_order_t_LCD_RGB_ELEMENT_ORDER_RGB,
                },
                bits_per_pixel: (Display::BYTES_PER_PIXEL * 8) as u32,
                vendor_config: &mut vendor_cfg as *mut _ as *mut core::ffi::c_void,
                ..Default::default()
            };

            esp!(sys::esp_lcd_new_panel_hx8394(
                mipi_dbi_io,
                &panel_cfg,
                &mut panel_handle
            ))?;
            esp!(sys::esp_lcd_panel_init(panel_handle))?;

            let mut fbs: [*mut core::ffi::c_void; 2] = [std::ptr::null_mut(); 2];
            esp!(sys::esp_lcd_dpi_panel_get_frame_buffer(
                panel_handle,
                2,
                &mut fbs[0],
                &mut fbs[1]
            ))?;

            let cbs = sys::esp_lcd_dpi_panel_event_callbacks_t {
                on_color_trans_done: None,
                on_refresh_done: Some(on_refresh_done),
            };
            esp!(sys::esp_lcd_dpi_panel_register_event_callbacks(
                panel_handle,
                &cbs,
                std::ptr::null_mut()
            ))?;

            Ok(Display {
                panel: panel_handle,
                io: mipi_dbi_io,
                bus: mipi_dsi_bus,
                _ldo: ldo_mipi_phy,
                fbs,
                front: 0,
                flip_mark: 0,
            })
        }
    }

    pub fn refreshes() -> u32 {
        REFRESHES.load(std::sync::atomic::Ordering::Relaxed)
    }

    pub fn draw<F, T>(&mut self, f: F) -> Result<T, EspError>
    where
        F: FnOnce(*mut u8, usize) -> Result<T, EspError>,
    {
        let back = 1 - self.front;
        let fb = self.fbs[back];
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(60);
        while REFRESHES.load(std::sync::atomic::Ordering::Relaxed) == self.flip_mark
            && std::time::Instant::now() < deadline
        {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let size = Display::WIDTH * Display::HEIGHT * Display::BYTES_PER_PIXEL;
        unsafe {
            let output = f(fb as *mut u8, size)?;
            esp!(sys::esp_cache_msync(
                fb,
                size,
                rs_cache_flags_RS_CACHE_MSYNC_FLAG_DIR_C2M as i32
            ))?;
            esp!(sys::esp_lcd_panel_draw_bitmap(
                self.panel,
                0,
                0,
                Display::WIDTH as i32,
                Display::HEIGHT as i32,
                fb
            ))?;
            self.front = back;
            self.flip_mark = REFRESHES.load(std::sync::atomic::Ordering::Relaxed);
            Ok(output)
        }
    }
}

impl Drop for Display {
    fn drop(&mut self) {
        unsafe {
            sys::esp_lcd_panel_del(self.panel);
            sys::esp_lcd_panel_io_del(self.io);
            sys::esp_lcd_del_dsi_bus(self.bus);
        }
    }
}

unsafe impl Send for Display {}
