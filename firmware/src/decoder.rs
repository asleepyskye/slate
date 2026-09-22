use esp_idf_svc::sys::{self, EspError, esp};

use crate::display::Display;

pub struct Decoder {
    pub engine: sys::jpeg_decoder_handle_t,
    pub input_buffer: *mut u8,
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

            let mut buf_size = 0usize;
            let input_buffer = sys::jpeg_alloc_decoder_mem(
                Display::WIDTH * Display::HEIGHT * 3,
                &sys::jpeg_decode_memory_alloc_cfg_t {
                    buffer_direction:
                        sys::jpeg_dec_buffer_alloc_direction_t_JPEG_DEC_ALLOC_INPUT_BUFFER,
                },
                &mut buf_size,
            ) as *mut u8;

            let decoder_cfg = sys::jpeg_decode_cfg_t {
                output_format: sys::jpeg_dec_output_format_t_JPEG_DECODE_OUT_FORMAT_RGB565,
                rgb_order: sys::jpeg_dec_rgb_element_order_t_JPEG_DEC_RGB_ELEMENT_ORDER_BGR,
                conv_std: sys::jpeg_yuv_rgb_conv_std_t_JPEG_YUV_RGB_CONV_STD_BT601,
                ..Default::default()
            };

            Ok(Decoder {
                engine,
                input_buffer,
                buf_size,
                decoder_cfg,
            })
        }
    }
    pub fn decode(
        &self,
        output_buffer: *mut u8,
        buffer_cap: usize,
        size: usize,
    ) -> Result<u32, EspError> {
        assert!(self.buf_size > size);
        assert!(buffer_cap > size);
        unsafe {
            let mut header = sys::jpeg_decode_picture_info_t::default();
            esp!(sys::jpeg_decoder_get_info(
                self.input_buffer,
                size as u32,
                &mut header
            ))?;

            // jpeg should be the same size as the screen
            assert_eq!(header.height as usize, Display::WIDTH);
            assert_eq!(header.width as usize, Display::HEIGHT);

            let mut out_len = 0u32;
            esp!(sys::jpeg_decoder_process(
                self.engine,
                &self.decoder_cfg,
                self.input_buffer,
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
