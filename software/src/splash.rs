use std::path::Path;
use std::sync::Arc;

use gpui::{
    AnyWindowHandle, AppContext, Context, FontWeight, HeadlessAppContext, IntoElement,
    ParentElement, Render, SharedString, Styled, Window, div, px, rgb, size,
};

use crate::config::{Config, hex};
use crate::frame;

struct Splash {
    bg: u32,
    tile: u32,
    text: u32,
    muted: u32,
    accent: u32,
    font: SharedString,
}

impl Render for Splash {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .bg(rgb(self.bg))
            .font_family(self.font.clone())
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(18.0))
            .child(
                div()
                    .flex()
                    .gap(px(14.0))
                    .children((0..3).map(|i| {
                        div()
                            .w(px(56.0))
                            .h(px(56.0))
                            .rounded(px(14.0))
                            .bg(rgb(if i == 1 { self.accent } else { self.tile }))
                    })),
            )
            .child(
                div()
                    .text_size(px(96.0))
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(self.text))
                    .child("slate"),
            )
            .child(
                div()
                    .text_size(px(30.0))
                    .text_color(rgb(self.accent))
                    .child("waiting for host"),
            )
            .child(
                div()
                    .text_size(px(20.0))
                    .text_color(rgb(self.muted))
                    .child("plug in usb and start slate on your computer"),
            )
    }
}

pub fn render(cfg: &Config, out: &Path) -> anyhow::Result<()> {
    let t = &cfg.theme;
    let view = Splash {
        bg: hex(&t.background),
        tile: hex(&t.tile),
        text: hex(&t.text),
        muted: hex(&t.muted),
        accent: hex(&t.accent),
        font: crate::config::resolve_font(&cfg.font, "sans-serif").into(),
    };
    let text = Arc::new(gpui_wgpu::CosmicTextSystem::new(&view.font));
    let mut cx = HeadlessAppContext::with_platform(text, Arc::new(()), || {
        Ok(Some(Box::new(gpui_wgpu::WgpuHeadlessRenderer::new()?)
            as Box<dyn gpui::PlatformHeadlessRenderer>))
    });
    let window = cx.open_window(
        size(px(cfg.width as f32), px(cfg.height as f32)),
        move |_, cx| cx.new(|_| view),
    )?;
    let any: AnyWindowHandle = window.into();
    cx.simulate_window_scale_factor_change(any, 1.0);
    cx.run_until_parked();
    let img = cx.update_window(any, |_, window, cx| {
        window.draw(cx).clear(cx);
        window.render_to_image()
    })??;
    let (mut rgb, w, h) = frame::rotate_to_rgb(img.as_raw(), img.width(), img.height(), cfg.rotation);
    let jpeg = frame::encode_device_jpeg(&mut rgb, w, h, 92, cfg.chroma)?;
    std::fs::write(out, &jpeg)?;
    eprintln!("wrote {} ({w}x{h}, {} bytes)", out.display(), jpeg.len());
    Ok(())
}
