use esp_idf_svc::sys::{self, EspError};
use std::sync::mpsc::sync_channel;

use crate::{
    decoder::Decoder,
    display::Display,
    usb::{
        Event::{self, FrameReady},
        Receiver,
    },
};
use lib::protocol::{Config, TouchInput, TouchPoint};

mod decoder;
mod display;
mod usb;

esp_idf_svc::sys::esp_app_desc!{}

const SPLASH: &[u8] = include_bytes!("../assets/splash.jpg");
const SPLASH_AFTER: std::time::Duration = std::time::Duration::from_secs(5);
const THREAD_STACK: usize = 12 * 1024;

fn main() -> Result<(), EspError> {
    sys::link_patches();
    esp_idf_svc::log::EspLogger::initialize_default();

    let reset_reason = unsafe { sys::esp_reset_reason() } as u8;
    log::info!("reset reason {reset_reason}");

    let mut display = Display::new()?;
    let decoder = Decoder::new()?;

    let splash = Decoder::alloc_input(SPLASH)?;
    let show_splash = |display: &mut Display| {
        if let Err(e) =
            display.draw(|out, cap| decoder.decode_from(splash, SPLASH.len(), out, cap))
        {
            log::warn!("splash: {e}");
        }
    };
    show_splash(&mut display);

    let (tx, rx) = sync_channel::<Event>(3);
    let (free_tx, free_rx) = sync_channel::<usize>(2);
    free_tx.send(0).unwrap();
    free_tx.send(1).unwrap();
    let mut recv = Receiver::new(
        decoder.input_buffers,
        decoder.buf_size,
        free_rx,
        free_tx.clone(),
        tx,
    )?;

    std::thread::Builder::new()
        .stack_size(THREAD_STACK)
        .spawn(move || -> Result<(), EspError> { recv.run() })
        .unwrap();

    std::thread::Builder::new().stack_size(THREAD_STACK).spawn(move || {
        let info = Config {
            pixel_format: Display::PIXEL_FORMAT,
            reset_reason,
            _reserved: [0; 2],
            width: Display::WIDTH as u16,
            height: Display::HEIGHT as u16,
        };
        loop {
            std::thread::sleep(std::time::Duration::from_secs(2));
            let _ = crate::usb::send(&info);
        }
    }).unwrap();

    std::thread::Builder::new().stack_size(THREAD_STACK).spawn(move || -> Result<(), EspError> {
        unsafe {
            let mut i2c_handle: sys::i2c_master_bus_handle_t = std::ptr::null_mut();
            let existing = (0..2).find(|&port| {
                sys::i2c_master_get_bus_handle(port, &mut i2c_handle) == sys::ESP_OK
            });
            match existing {
                Some(port) => log::info!("touch: reusing i2c bus on port {port}"),
                None => {
                    let bus_cfg = sys::i2c_master_bus_config_t {
                        i2c_port: sys::i2c_port_t_I2C_NUM_0 as i32,
                        sda_io_num: sys::gpio_num_t_GPIO_NUM_7,
                        scl_io_num: sys::gpio_num_t_GPIO_NUM_8,
                        __bindgen_anon_1: sys::i2c_master_bus_config_t__bindgen_ty_1 {
                            clk_source: sys::soc_periph_i2c_clk_src_t_I2C_CLK_SRC_DEFAULT,
                        },
                        glitch_ignore_cnt: 7,
                        ..Default::default()
                    };
                    sys::esp!(sys::i2c_new_master_bus(&bus_cfg, &mut i2c_handle))?;
                }
            }

            let mut addr: u16 = 0x5D;
            if sys::i2c_master_probe(i2c_handle, addr, 100) != sys::ESP_OK {
                addr = 0x14;
                sys::esp!(sys::i2c_master_probe(i2c_handle, addr, 100))?;
            }

            let mut touch_io_cfg = sys::esp_lcd_panel_io_i2c_config_t {
                dev_addr: addr as u32,
                scl_speed_hz: 400000,
                control_phase_bytes: 1,
                dc_bit_offset: 0,
                lcd_cmd_bits: 16,
                ..Default::default()
            };
            touch_io_cfg.flags.set_disable_control_phase(1);

            let mut touch_io: sys::esp_lcd_panel_io_handle_t = std::ptr::null_mut();
            sys::esp!(sys::esp_lcd_new_panel_io_i2c_v2(
                i2c_handle,
                &touch_io_cfg,
                &mut touch_io
            ))?;

            let touch_cfg = sys::esp_lcd_touch_config_t {
                x_max: Display::WIDTH as u16,
                y_max: Display::HEIGHT as u16,
                rst_gpio_num: sys::gpio_num_t_GPIO_NUM_NC,
                int_gpio_num: sys::gpio_num_t_GPIO_NUM_NC,
                // levels: {
                //     reset: 0,
                //     interrupt: 0,
                // },
                // flags: {
                //     // Flip these if your reported coordinates don't match where you
                //     // actually pressed. Set swap_xy + one mirror for landscape.
                //     swap_xy: 0,
                //     mirror_x: 0,
                //     mirror_y: 0,
                // },
                ..Default::default()
            };
            let mut touch_handle: sys::esp_lcd_touch_handle_t = std::ptr::null_mut();
            sys::esp!(sys::esp_lcd_touch_new_i2c_gt911(
                touch_io,
                &touch_cfg,
                &mut touch_handle
            ))?;

            let [mut x, mut y, mut size] = [[0u16; 5]; 3];
            let mut count = 0u8;
            let mut was_down = false;

            loop {
                sys::esp!(sys::esp_lcd_touch_read_data(touch_handle))?;
                let down = sys::esp_lcd_touch_get_coordinates(
                    touch_handle,
                    x.as_mut_ptr(),
                    y.as_mut_ptr(),
                    size.as_mut_ptr(),
                    &mut count,
                    5,
                );
                if down {
                    let mut points = [TouchPoint {
                        x: 0,
                        y: 0,
                        size: 0,
                    }; 5];
                    for i in 0..count {
                        points[i as usize].x = x[i as usize];
                        points[i as usize].y = y[i as usize];
                        points[i as usize].size = size[i as usize];
                    }
                    let evt = TouchInput {
                        count: count as u16,
                        points,
                    };
                    crate::usb::send(&evt)?;
                    was_down = true;
                } else if was_down {
                    crate::usb::send(&TouchInput {
                        count: 0,
                        points: [TouchPoint {
                            x: 0,
                            y: 0,
                            size: 0,
                        }; 5],
                    })?;
                    was_down = false;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        }
    }).unwrap();

    let mut frames = 0u32;
    let mut busy = std::time::Duration::ZERO;
    let mut window = std::time::Instant::now();
    let mut last_frame: Option<std::time::Instant> = None;
    let mut dropped = 0u32;
    let mut refresh_mark = Display::refreshes();
    loop {
        let evt = match rx.recv_timeout(std::time::Duration::from_millis(500)) {
            Ok(mut evt) => {
                while let Ok(newer) = rx.try_recv() {
                    let FrameReady { buf, .. } = evt;
                    let _ = free_tx.send(buf);
                    dropped += 1;
                    evt = newer;
                }
                evt
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                if last_frame.is_some_and(|t| t.elapsed() > SPLASH_AFTER) {
                    log::info!("no frames for {SPLASH_AFTER:?}, showing splash");
                    show_splash(&mut display);
                    last_frame = None;
                }
                continue;
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        };
        let start = std::time::Instant::now();
        match evt {
            FrameReady { buf, len, seq } => {
                if let Err(e) = display.draw(|out, cap| decoder.decode(buf, len, out, cap)) {
                    log::warn!("frame {seq}: {e}");
                }
                let _ = free_tx.send(buf);
                last_frame = Some(std::time::Instant::now());
            }
        }
        frames += 1;
        busy += start.elapsed();
        if window.elapsed() >= std::time::Duration::from_secs(1) {
            let refreshes = Display::refreshes();
            log::info!(
                "{frames} fps, {:?} avg decode+flip, {dropped} stale dropped, panel {} Hz",
                busy / frames.max(1),
                refreshes.wrapping_sub(refresh_mark)
            );
            refresh_mark = refreshes;
            dropped = 0;
            frames = 0;
            busy = std::time::Duration::ZERO;
            window = std::time::Instant::now();
        }
    }
    Ok(())
}
