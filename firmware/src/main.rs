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
use lib::protocol::{TouchInput, TouchPoint};

mod decoder;
mod display;
mod usb;

esp_idf_svc::sys::esp_app_desc!{}

fn main() -> Result<(), EspError> {
    sys::link_patches();
    esp_idf_svc::log::EspLogger::initialize_default();

    let mut display = Display::new()?;
    let decoder = Decoder::new()?;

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

    std::thread::spawn(move || -> Result<(), EspError> { recv.run() });

    std::thread::spawn(move || -> Result<(), EspError> {
        unsafe {
            let mut i2c_handle: sys::i2c_master_bus_handle_t = std::ptr::null_mut();
            let bus_cfg = sys::i2c_master_bus_config_t {
                i2c_port: sys::i2c_port_t_I2C_NUM_0 as i32,
                sda_io_num: sys::gpio_num_t_GPIO_NUM_7,
                scl_io_num: sys::gpio_num_t_GPIO_NUM_8,
                glitch_ignore_cnt: 7,
                ..Default::default()
            };
            sys::esp!(sys::i2c_new_master_bus(&bus_cfg, &mut i2c_handle))?;

            let mut addr: u16 = 0x5D;
            if sys::i2c_master_probe(i2c_handle, addr, 100) != sys::ESP_OK {
                addr = 0x14;
                sys::esp!(sys::i2c_master_probe(i2c_handle, addr, 100))?;
            }

            let touch_io_cfg = sys::esp_lcd_panel_io_i2c_config_t {
                dev_addr: addr as u32,
                scl_speed_hz: 400000,
                ..Default::default()
            };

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
    });

    let mut frames = 0u32;
    let mut busy = std::time::Duration::ZERO;
    let mut window = std::time::Instant::now();
    for evt in rx {
        let start = std::time::Instant::now();
        match evt {
            FrameReady { buf, len, seq } => {
                if let Err(e) = display.draw(|out, cap| decoder.decode(buf, len, out, cap)) {
                    log::warn!("frame {seq}: {e}");
                }
                let _ = free_tx.send(buf);
            }
        }
        frames += 1;
        busy += start.elapsed();
        if window.elapsed() >= std::time::Duration::from_secs(1) {
            log::info!(
                "{frames} fps, {:?} avg decode+flip",
                busy / frames.max(1)
            );
            frames = 0;
            busy = std::time::Duration::ZERO;
            window = std::time::Instant::now();
        }
    }
    Ok(())
}
