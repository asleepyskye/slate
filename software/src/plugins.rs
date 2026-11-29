use gpui::AnyElement;

use crate::config::Config;
use crate::touch::P;

#[derive(Default)]
pub struct Plugins;

impl Plugins {
    pub fn configure(&mut self, _cfg: &Config) {}

    pub fn poll(&mut self) -> bool {
        false
    }

    pub fn event(&mut self, _tile: usize, _page: usize, _what: &str, _at: P, _w: f32, _h: f32) {}

    pub fn render(
        &self,
        _page: usize,
        _tile: usize,
        _w: f32,
        _h: f32,
        _text: u32,
        _muted: u32,
        _accent: u32,
    ) -> Option<AnyElement> {
        None
    }
}
