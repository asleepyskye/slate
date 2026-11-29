use esp_idf_svc::sys::{self, EspError, esp};

use crate::display::Display;

pub struct Decoder {
    pub engine: sys::jpeg_decoder_handle_t,
    pub input_buffers: [*mut u8; 2],
    pub buf_size: usize,
    decoder_cfg: sys::jpeg_decode_cfg_t,
}

impl Decoder {
    pub fn new() -> Result<Self, EspError> {
        unsafe {
            let eng_cfg = sys::jpeg_decode_engine_cfg_t {
                timeout_ms: 100,
                ..Default::default()
            };

            let mut engine: sys::jpeg_decoder_handle_t = std::ptr::null_mut();
            esp!(sys::jpeg_new_decoder_engine(&eng_cfg, &mut engine))?;

            let mut buf_size = usize::MAX;
            let mut input_buffers = [std::ptr::null_mut(); 2];
            for b in &mut input_buffers {
                let mut size = 0usize;
                *b = sys::jpeg_alloc_decoder_mem(
                    Display::WIDTH * Display::HEIGHT * 3,
                    &sys::jpeg_decode_memory_alloc_cfg_t {
                        buffer_direction:
                            sys::jpeg_dec_buffer_alloc_direction_t_JPEG_DEC_ALLOC_INPUT_BUFFER,
                    },
                    &mut size,
                ) as *mut u8;
                if b.is_null() {
                    return Err(EspError::from_infallible::<{ sys::ESP_ERR_NO_MEM }>());
                }
                buf_size = buf_size.min(size);
            }

            let decoder_cfg = sys::jpeg_decode_cfg_t {
                output_format: if cfg!(feature = "rgb565") {
                    sys::jpeg_dec_output_format_t_JPEG_DECODE_OUT_FORMAT_RGB565
                } else {
                    sys::jpeg_dec_output_format_t_JPEG_DECODE_OUT_FORMAT_RGB888
                },
                rgb_order: sys::jpeg_dec_rgb_element_order_t_JPEG_DEC_RGB_ELEMENT_ORDER_BGR,
                conv_std: sys::jpeg_yuv_rgb_conv_std_t_JPEG_YUV_RGB_CONV_STD_BT601,
                ..Default::default()
            };

            Ok(Decoder {
                engine,
                input_buffers,
                buf_size,
                decoder_cfg,
            })
        }
    }

    pub fn decode(
        &self,
        input: usize,
        size: usize,
        output_buffer: *mut u8,
        buffer_cap: usize,
    ) -> Result<u32, EspError> {
        if size == 0 || size > self.buf_size || input >= self.input_buffers.len() {
            return Err(EspError::from_infallible::<{ sys::ESP_ERR_INVALID_SIZE }>());
        }
        self.decode_from(self.input_buffers[input], size, output_buffer, buffer_cap)
    }

    pub fn alloc_input(data: &[u8]) -> Result<*mut u8, EspError> {
        unsafe {
            let mut size = 0usize;
            let buf = sys::jpeg_alloc_decoder_mem(
                data.len(),
                &sys::jpeg_decode_memory_alloc_cfg_t {
                    buffer_direction:
                        sys::jpeg_dec_buffer_alloc_direction_t_JPEG_DEC_ALLOC_INPUT_BUFFER,
                },
                &mut size,
            ) as *mut u8;
            if buf.is_null() || size < data.len() {
                return Err(EspError::from_infallible::<{ sys::ESP_ERR_NO_MEM }>());
            }
            std::ptr::copy_nonoverlapping(data.as_ptr(), buf, data.len());
            Ok(buf)
        }
    }

    pub fn decode_from(
        &self,
        src: *mut u8,
        size: usize,
        output_buffer: *mut u8,
        buffer_cap: usize,
    ) -> Result<u32, EspError> {
        unsafe {
            let mut header = sys::jpeg_decode_picture_info_t::default();
            esp!(sys::jpeg_decoder_get_info(src, size as u32, &mut header))?;

            if header.width as usize != Display::WIDTH || header.height as usize != Display::HEIGHT
            {
                log::warn!(
                    "jpeg is {}x{}, panel is {}x{}",
                    header.width,
                    header.height,
                    Display::WIDTH,
                    Display::HEIGHT
                );
                return Err(EspError::from_infallible::<{ sys::ESP_ERR_INVALID_SIZE }>());
            }

            let mut out_len = 0u32;
            esp!(sys::jpeg_decoder_process(
                self.engine,
                &self.decoder_cfg,
                src,
                size as u32,
                output_buffer,
                buffer_cap as u32,
                &mut out_len,
            ))?;
            Ok(out_len)
        }
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        unsafe {
            sys::jpeg_del_decoder_engine(self.engine);
        }
    }
}

unsafe impl Send for Decoder {}
